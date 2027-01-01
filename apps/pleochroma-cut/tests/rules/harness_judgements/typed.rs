//! What the scenarios of the typed offset, the canceled drag, the Material Editor, the tray rows
//! and the edit after Undo must compare, so that a broken app is a finding.

use pleochroma_editor::solve_policy::AUTO_SOLVE_DEBOUNCE;

use super::{Held, held, scenario_source};

pub(super) const HELD: &[Held] = &[
    held(
        "offset_commits.rs",
        "fn expect_refused(",
        &["RefusedOffset", ".problems(route)"],
        &["solve_generation("],
    ),
    held(
        "offset_commits.rs",
        "fn refuse_through_both_routes(",
        &[r#""Enter""#, "REFUSED_ON_LEAVING", r#""leaving""#],
        &[],
    ),
    held(
        "offset_commits.rs",
        "fn refuse_through_both_routes(",
        &["solve_entries()", "pump(DEBOUNCE_MS)"],
        &["solve_generation("],
    ),
    held(
        "offset_commits.rs",
        "fn commit_note_without_solve(",
        &["solve_entries()", "pump(DEBOUNCE_MS)"],
        &["solve_generation("],
    ),
    held("offset_commits.rs", "", &[], &["fn focus("]),
    held(
        "pattern_pointer.rs",
        "fn color_pattern_pointer(",
        &["canceled_drag::problem("],
        &[],
    ),
    held(
        "own_material.rs",
        "fn editor_copies_a_files_material(",
        &[
            r#"Control::named("Cancel")"#,
            r#"Control::named("Discard")"#,
            r#""own-material-editor-discarded""#,
        ],
        &[],
    ),
    held(
        "parameter_panel_effects.rs",
        "fn tray_texts_follow_the_effective_light(",
        &[r#""tray-choice-kept""#],
        &[],
    ),
    held(
        "parameter_panel_effects.rs",
        "",
        &[],
        &[r#""tray-shadow-enabled""#],
    ),
    held(
        "recording_checks.rs",
        "fn edit_after_undo_drops_the_redo(",
        &[r#""the edit also changed Pavilion Main""#],
        &["wrong.is_err()"],
    ),
];

/// The mock time the offset scenario gives a wrong solve is long enough for it to start.
#[test]
fn the_debounce_fires_inside_the_window_the_scenario_gives_it() {
    let source = scenario_source("offset_commits.rs");
    let code = source.code_and_strings();
    let given = code
        .split_once("const DEBOUNCE_MS: u64 =")
        .and_then(|(_, rest)| rest.split_once(';'))
        .and_then(|(value, _)| value.trim().parse::<u128>().ok());
    assert!(
        given.is_some_and(|millis| millis > AUTO_SOLVE_DEBOUNCE.as_millis()),
        "the scenario waits {given:?} ms"
    );
}
