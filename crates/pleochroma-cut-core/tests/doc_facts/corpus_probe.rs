//! Points about the corpus probe: the ones whose
//! place is a probe example, read as text.

const CORPUS_PROBE: &str = include_str!("../../examples/manufacturability_corpus_probe.rs");

/// The corpus probe does not clone the schedule's footnotes (the probe only
/// reads the schedule, so it holds no `footnotes` copy at all), as `meet_masts_golden.rs` moves
/// them and never clones them either.
#[test]
fn the_corpus_probe_does_not_clone_the_schedule_footnotes() {
    let golden = include_str!("../meet_masts_golden.rs");
    for (name, text) in [
        ("manufacturability_corpus_probe.rs", CORPUS_PROBE),
        ("meet_masts_golden.rs", golden),
    ] {
        assert!(
            !text.contains(concat!("footnotes", ".clone()")),
            "{name} clones the footnotes"
        );
    }
    assert!(
        CORPUS_PROBE.contains("parse_asc"),
        "the probe no longer reads a schedule: the point has moved"
    );
}
