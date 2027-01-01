//! No shipped file of the crate starts a thread in a way that panics: `Scope::spawn` panics
//! when the system refuses a thread, so split calculations start theirs through
//! `pleochroma::share_out`.

use std::collections::BTreeMap;

use pleochroma_rules::{SourceText, problems, production_files, thread_starts};

use super::crate_dir;

/// The features that only test and benchmark builds turn on.
const OFF_FEATURES: &[&str] = &["gpu-self-test", "gpu-bench-telemetry"];

/// The files that may start a thread, each with its reason.
const MAY_START: &[(&str, &str)] = &[
    ("src/share_out.rs", "the helper itself"),
    (
        "src/renderer/denoise/pass.rs",
        "`run_scoped` stops starting at a refusal and works itself",
    ),
    (
        "src/color/metrics/pose_batch.rs",
        "`spawn_gate_workers` answers a refusal with `WorkerSpawnError`",
    ),
    (
        "src/renderer/gpu_backend/stream.rs",
        "a `Builder` whose refusal is answered",
    ),
    (
        "src/renderer/gpu_backend/warm_plan.rs",
        "a `Builder` whose refusal is answered",
    ),
];

/// The thread starts of every shipped file that has some.
fn shipped_starts() -> BTreeMap<String, usize> {
    let files = production_files(crate_dir(), OFF_FEATURES)
        .unwrap_or_else(|error| panic!("cannot read the crate: {error}"));
    files
        .iter()
        .filter_map(|file| {
            let text = file
                .text()
                .unwrap_or_else(|| panic!("{} is not UTF-8", file.path));
            let source = SourceText::new(&file.path, text)?.without_test_items(OFF_FEATURES);
            let count = thread_starts(&source).len();
            (count > 0).then(|| (file.path.clone(), count))
        })
        .collect()
}

#[test]
fn a_split_pass_starts_its_threads_through_the_helper() {
    let found = problems(&shipped_starts(), MAY_START);
    assert!(found.is_empty(), "{}", found.join("\n"));

    let row = [("a.rs", "a sample")];
    let one = BTreeMap::from([("a.rs".to_owned(), 1)]);
    let two = BTreeMap::from([("a.rs".to_owned(), 2)]);
    assert_eq!(problems(&one, &[]).len(), 1, "a start without a row");
    assert_eq!(
        problems(&BTreeMap::new(), &row).len(),
        1,
        "a row without a start"
    );
    assert!(problems(&two, &row).is_empty(), "a listed file");
}
