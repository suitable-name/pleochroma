//! The worker behind the view card rates the pose alone. No tilt profile is computed for
//! it under the viewed lighting, and none is carried to the window; a tilt curve is scored
//! under the standard, by the tilt dialog.

/// The files the worker's result passes through on its way to the window.
const PATH_OF_THE_RESULT: [(&str, &str); 7] = [
    (
        "metrics_worker.rs",
        include_str!("../src/bridge/render_thread/metrics_worker.rs"),
    ),
    (
        "figures.rs",
        include_str!("../src/bridge/render_thread/metrics_worker/figures.rs"),
    ),
    (
        "display_thread.rs",
        include_str!("../src/bridge/render_thread/display_thread.rs"),
    ),
    (
        "frame_helpers.rs",
        include_str!("../src/bridge/render_thread/frame_helpers.rs"),
    ),
    ("state.rs", include_str!("../src/gui/main_window/state.rs")),
    ("tilt.slint", include_str!("../ui/models/tilt.slint")),
    (
        "performance_graph_dialog.slint",
        include_str!("../ui/components/performance_graph_dialog.slint"),
    ),
];

/// The names the profile was carried by. The four-axis curves of the dialog have the same
/// beginnings, followed by `_extra`.
const CARRIERS: [&str; 3] = [
    concat!("graph_", "brilliance"),
    concat!("graph_", "extinction"),
    concat!("graph_", "windowing"),
];

/// The lines of `text` that name a carrier of the profile.
fn profile_lines<'a>(name: &str, text: &'a str) -> Vec<(String, &'a str)> {
    text.lines()
        .filter(|line| {
            CARRIERS.iter().any(|carrier| {
                line.match_indices(carrier)
                    .any(|(at, _)| !line[at + carrier.len()..].starts_with("_extra"))
            })
        })
        .map(|line| (name.to_owned(), line.trim()))
        .collect()
}

/// Fails when a tilt profile is computed for the view card or carried to the window.
#[test]
fn no_tilt_profile_is_computed_for_the_view_card() {
    let found: Vec<_> = PATH_OF_THE_RESULT
        .iter()
        .flat_map(|(name, text)| profile_lines(name, text))
        .collect();
    assert_eq!(found, [] as [(String, &str); 0]);
    // The worker and its evaluator.
    for (name, worker) in &PATH_OF_THE_RESULT[..2] {
        for call in [
            concat!("compute_or_reuse_", "metrics"),
            concat!("evaluate_angular_", "profile"),
        ] {
            assert!(!worker.contains(call), "{name} names {call}");
        }
    }
}

/// The control of the scan: a carried profile is found, the dialog's four-axis curves are not.
#[test]
fn a_planted_profile_is_found() {
    let planted = format!(
        "a: {}_path,\nb: {}_extra_paths,\nc: {}_extra_axes, {},\n",
        CARRIERS[0], CARRIERS[1], CARRIERS[2], CARRIERS[2]
    );
    let lines: Vec<&str> = profile_lines("planted", &planted)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].starts_with("a:") && lines[1].starts_with("c:"),
        "{lines:?}"
    );
}
